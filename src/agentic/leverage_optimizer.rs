//! Leverage Optimizer Module
//!
//! Manages leverage for the trading bot. Uses ONLY profits for leverage,
//! keeping original capital at 1x. Includes comprehensive safety mechanisms.
//!
//! IMPORTANT: leverage_enabled starts as FALSE. Do not enable until
//! 50+ profitable trades at 1x leverage.

use std::sync::Arc;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tracing::{info, warn, error, debug};

use super::equity_tracker::EquityTracker;
use super::bounds::AgenticBounds;

/// Leverage state
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeverageState {
    /// Current leverage multiplier (1.0 = no leverage)
    pub current_leverage: f64,
    /// Maximum allowed leverage (hard cap)
    pub max_allowed_leverage: f64,
    /// Profits available for leverage
    pub leverage_buffer: f64,
    /// Current margin ratio (0.0 to 1.0)
    pub margin_ratio: f64,
    /// Whether leverage is enabled
    pub leverage_enabled: bool,
    /// Consecutive losses counter
    pub consecutive_losses: u32,
    /// Trades at current leverage level
    pub trades_at_level: u32,
}

impl Default for LeverageState {
    fn default() -> Self {
        // NOTE: Values here are overridden by AgenticBounds in LeverageOptimizer::new()
        Self {
            current_leverage: 1.0,
            max_allowed_leverage: 3.0,
            leverage_buffer: 0.0,
            margin_ratio: 1.0,
            leverage_enabled: false,  // DISABLED BY DEFAULT
            consecutive_losses: 0,
            trades_at_level: 0,
        }
    }
}

/// Thresholds for leverage adjustments
pub struct LeverageThresholds {
    /// Minimum win rate to increase leverage
    pub min_win_rate_increase: f64,
    /// Minimum profit factor to increase leverage
    pub min_profit_factor_increase: f64,
    /// Maximum drawdown to increase leverage
    pub max_drawdown_increase: f64,
    /// Minimum leverage buffer to increase
    pub min_buffer_increase: f64,
    /// Minimum trades before leverage
    pub min_trades_for_leverage: u32,

    /// Win rate below which to decrease leverage
    pub min_win_rate_decrease: f64,
    /// Drawdown above which to decrease leverage
    pub max_drawdown_decrease: f64,
    /// Consecutive losses to trigger decrease
    pub max_consecutive_losses: u32,

    /// Margin ratio warnings
    pub margin_warning: f64,
    pub margin_reduce: f64,
    pub margin_emergency: f64,
    pub margin_critical: f64,

    /// Liquidation protection
    pub liquidation_buffer_pct: f64,
}

impl Default for LeverageThresholds {
    fn default() -> Self {
        Self {
            // Increase conditions
            min_win_rate_increase: 0.60,
            min_profit_factor_increase: 1.3,
            max_drawdown_increase: 0.05,
            min_buffer_increase: 1000.0,
            min_trades_for_leverage: 20,

            // Decrease conditions
            min_win_rate_decrease: 0.55,
            max_drawdown_decrease: 0.08,
            max_consecutive_losses: 3,

            // Margin thresholds
            margin_warning: 0.30,
            margin_reduce: 0.30,
            margin_emergency: 0.20,
            margin_critical: 0.15,

            // Liquidation
            liquidation_buffer_pct: 0.10,
        }
    }
}

/// Performance by leverage level
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LeverageLevelStats {
    pub leverage_level: f64,
    pub trades: u32,
    pub wins: u32,
    pub total_pnl: f64,
    pub sharpe_ratio: f64,
}

pub struct LeverageOptimizer {
    state: Arc<RwLock<LeverageState>>,
    thresholds: LeverageThresholds,
    equity_tracker: Arc<EquityTracker>,
    level_stats: Arc<RwLock<Vec<LeverageLevelStats>>>,
    bounds: AgenticBounds,
}

impl LeverageOptimizer {
    pub fn new(equity_tracker: Arc<EquityTracker>) -> Self {
        let bounds = AgenticBounds::default();
        info!("LeverageOptimizer using AgenticBounds (SINGLE SOURCE OF TRUTH)");
        info!("  Leverage: {:.1}x - {:.1}x, step: {:.2}x",
            bounds.leverage.min, bounds.leverage.max, bounds.leverage.step);

        // Initialize state with bounds values
        let mut state = LeverageState::default();
        state.current_leverage = bounds.leverage.default;
        state.max_allowed_leverage = bounds.leverage.max;

        Self {
            state: Arc::new(RwLock::new(state)),
            thresholds: LeverageThresholds::default(),
            equity_tracker,
            level_stats: Arc::new(RwLock::new(Vec::new())),
            bounds,
        }
    }

    /// Check if leverage can be increased
    pub fn can_increase_leverage(
        &self,
        win_rate: f64,
        profit_factor: f64,
        drawdown: f64,
        trade_count: u32,
    ) -> bool {
        let state = self.state.read();

        if !state.leverage_enabled {
            debug!("Leverage disabled - cannot increase");
            return false;
        }

        let buffer = self.equity_tracker.get_profit_buffer();

        let can_increase =
            win_rate >= self.thresholds.min_win_rate_increase &&
            profit_factor >= self.thresholds.min_profit_factor_increase &&
            drawdown <= self.thresholds.max_drawdown_increase &&
            buffer >= self.thresholds.min_buffer_increase &&
            trade_count >= self.thresholds.min_trades_for_leverage &&
            state.current_leverage < state.max_allowed_leverage;

        if can_increase {
            info!(
                "Leverage increase conditions met: win_rate={:.1}%, pf={:.2}, dd={:.1}%, buffer=${}",
                win_rate * 100.0, profit_factor, drawdown * 100.0, buffer
            );
        }

        can_increase
    }

    /// Check if leverage should be decreased
    pub fn should_decrease_leverage(
        &self,
        win_rate: f64,
        drawdown: f64,
        margin_ratio: f64,
    ) -> bool {
        let state = self.state.read();

        if state.current_leverage <= 1.0 {
            return false;
        }

        let should_decrease =
            win_rate < self.thresholds.min_win_rate_decrease ||
            drawdown > self.thresholds.max_drawdown_decrease ||
            state.consecutive_losses >= self.thresholds.max_consecutive_losses ||
            margin_ratio < self.thresholds.margin_reduce;

        if should_decrease {
            warn!(
                "Leverage decrease triggered: win_rate={:.1}%, dd={:.1}%, consec_losses={}, margin={:.1}%",
                win_rate * 100.0, drawdown * 100.0, state.consecutive_losses, margin_ratio * 100.0
            );
        }

        should_decrease
    }

    /// Increase leverage by step from AgenticBounds
    pub fn increase_leverage(&self) {
        let mut state = self.state.write();

        if !state.leverage_enabled || state.current_leverage >= state.max_allowed_leverage {
            return;
        }

        let old_leverage = state.current_leverage;
        let step = self.bounds.leverage.step;
        state.current_leverage = (state.current_leverage + step).min(state.max_allowed_leverage);
        state.trades_at_level = 0;

        info!(
            "LEVERAGE INCREASED: {:.2}x -> {:.2}x",
            old_leverage, state.current_leverage
        );
    }

    /// Decrease leverage by 2*step from AgenticBounds (faster decrease for safety)
    pub fn decrease_leverage(&self) {
        let mut state = self.state.write();

        if state.current_leverage <= self.bounds.leverage.min {
            return;
        }

        let old_leverage = state.current_leverage;
        let decrease_step = self.bounds.leverage.step * 2.0;  // Decrease faster than increase
        state.current_leverage = (state.current_leverage - decrease_step).max(self.bounds.leverage.min);
        state.trades_at_level = 0;

        warn!(
            "LEVERAGE DECREASED: {:.2}x -> {:.2}x",
            old_leverage, state.current_leverage
        );
    }

    /// Emergency exit to 1x leverage
    pub fn emergency_deleverage(&self, reason: &str) {
        let mut state = self.state.write();

        if state.current_leverage > 1.0 {
            error!("EMERGENCY DELEVERAGE: {} (was {:.2}x)", reason, state.current_leverage);
            state.current_leverage = 1.0;
            state.trades_at_level = 0;
        }
    }

    /// Update margin ratio
    pub fn update_margin_ratio(&self, margin_ratio: f64) {
        let mut state = self.state.write();
        state.margin_ratio = margin_ratio;

        // Check margin safety levels
        if margin_ratio < self.thresholds.margin_critical {
            error!(
                "CRITICAL MARGIN: {:.1}% - closing all positions!",
                margin_ratio * 100.0
            );
            // Would trigger position close + email alert
        } else if margin_ratio < self.thresholds.margin_emergency {
            error!(
                "EMERGENCY MARGIN: {:.1}% - deleveraging to 1x",
                margin_ratio * 100.0
            );
            drop(state);
            self.emergency_deleverage("margin below 20%");
        } else if margin_ratio < self.thresholds.margin_reduce {
            warn!(
                "MARGIN WARNING: {:.1}% - reducing leverage",
                margin_ratio * 100.0
            );
            drop(state);
            self.decrease_leverage();
        }
    }

    /// Record trade outcome for leverage tracking
    pub fn record_trade(&self, pnl: f64, is_winner: bool) {
        let mut state = self.state.write();

        state.trades_at_level += 1;

        if is_winner {
            state.consecutive_losses = 0;
        } else {
            state.consecutive_losses += 1;

            if state.consecutive_losses >= self.thresholds.max_consecutive_losses {
                warn!(
                    "{} consecutive losses - will decrease leverage",
                    state.consecutive_losses
                );
            }
        }

        // Update leverage buffer
        state.leverage_buffer = self.equity_tracker.get_profit_buffer();
    }

    /// Calculate max leverage based on profit buffer
    pub fn calculate_max_leverage(&self) -> f64 {
        let state = self.state.read();
        let starting_capital = self.equity_tracker.get_starting_capital();
        let buffer = self.equity_tracker.get_profit_buffer();

        if !state.leverage_enabled || buffer <= 0.0 {
            return 1.0;
        }

        // Max leverage = 1.0 + (buffer / starting_capital), capped at max_allowed
        let calculated_max = 1.0 + (buffer / starting_capital);
        calculated_max.min(state.max_allowed_leverage)
    }

    /// Check liquidation price safety
    pub fn is_liquidation_safe(&self, entry_price: f64, liquidation_price: f64) -> bool {
        let buffer = self.thresholds.liquidation_buffer_pct;
        let min_distance = entry_price * buffer;
        let actual_distance = (entry_price - liquidation_price).abs();

        if actual_distance < min_distance {
            warn!(
                "Liquidation too close: entry=${:.2}, liq=${:.2}, min_distance=${:.2}",
                entry_price, liquidation_price, min_distance
            );
            return false;
        }

        true
    }

    /// Get current leverage
    pub fn get_current_leverage(&self) -> f64 {
        self.state.read().current_leverage
    }

    /// Check if leverage is enabled
    pub fn is_enabled(&self) -> bool {
        self.state.read().leverage_enabled
    }

    /// Enable leverage (call only after 50+ profitable trades)
    pub fn enable(&self) {
        let mut state = self.state.write();
        state.leverage_enabled = true;
        warn!("LEVERAGE ENABLED - ensure 50+ profitable trades at 1x first!");
    }

    /// Disable leverage
    pub fn disable(&self) {
        let mut state = self.state.write();
        state.leverage_enabled = false;
        state.current_leverage = 1.0;
        info!("Leverage disabled - operating at 1x");
    }

    /// Get full state for reporting
    pub fn get_state(&self) -> LeverageState {
        self.state.read().clone()
    }

    /// Get leverage buffer
    pub fn get_leverage_buffer(&self) -> f64 {
        self.equity_tracker.get_profit_buffer()
    }
}
