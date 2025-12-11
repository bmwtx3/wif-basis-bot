//! Equity Tracker Module
//!
//! Tracks current equity, peak equity, and drawdown for Kelly compounding.
//! Provides real-time position sizing based on current equity.

use std::sync::Arc;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tracing::{info, warn, error};

/// Equity state for Kelly compounding
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EquityState {
    /// Starting capital (never changes)
    pub starting_capital: f64,
    /// Current equity (starting + realized P&L)
    pub current_equity: f64,
    /// Peak equity reached (for drawdown calculation)
    pub peak_equity: f64,
    /// Realized P&L total
    pub realized_pnl: f64,
    /// Number of trades
    pub trade_count: u32,
}

impl Default for EquityState {
    fn default() -> Self {
        Self {
            starting_capital: 3000.0, // WIF bot lower capital
            current_equity: 10000.0,
            peak_equity: 10000.0,
            realized_pnl: 0.0,
            trade_count: 0,
        }
    }
}

/// Safety caps for position sizing
pub struct EquitySafetyCaps {
    /// Maximum position as fraction of equity (0.40 = 40%)
    pub max_position_pct: f64,
    /// Minimum position in USD
    pub min_position_usd: f64,
    /// Minimum position in SOL
    pub min_position_sol: f64,
    /// Drawdown threshold to pause trading (0.15 = 15%)
    pub drawdown_pause_threshold: f64,
}

impl Default for EquitySafetyCaps {
    fn default() -> Self {
        Self {
            max_position_pct: 0.40,
            min_position_usd: 1000.0,
            min_position_sol: 10.0,
            drawdown_pause_threshold: 0.15,
        }
    }
}

pub struct EquityTracker {
    state: Arc<RwLock<EquityState>>,
    caps: EquitySafetyCaps,
    is_paused: Arc<RwLock<bool>>,
}

impl EquityTracker {
    pub fn new(starting_capital: f64) -> Self {
        let state = EquityState {
            starting_capital,
            current_equity: starting_capital,
            peak_equity: starting_capital,
            realized_pnl: 0.0,
            trade_count: 0,
        };

        info!(
            "EquityTracker initialized: starting_capital=${}, current_equity=${}",
            starting_capital, starting_capital
        );

        Self {
            state: Arc::new(RwLock::new(state)),
            caps: EquitySafetyCaps::default(),
            is_paused: Arc::new(RwLock::new(false)),
        }
    }

    /// Update equity after a trade closes
    pub fn record_trade_pnl(&self, pnl: f64) {
        let mut state = self.state.write();

        state.realized_pnl += pnl;
        state.current_equity = state.starting_capital + state.realized_pnl;
        state.trade_count += 1;

        // Update peak equity
        if state.current_equity > state.peak_equity {
            state.peak_equity = state.current_equity;
            info!(
                "New peak equity: ${:.2} (trade #{}, pnl: ${:.2})",
                state.peak_equity, state.trade_count, pnl
            );
        }

        // Check drawdown
        let drawdown = self.calculate_drawdown_internal(&state);
        if drawdown >= self.caps.drawdown_pause_threshold {
            error!(
                "DRAWDOWN PAUSE: Equity dropped {:.1}% from peak (threshold: {:.1}%)",
                drawdown * 100.0, self.caps.drawdown_pause_threshold * 100.0
            );
            error!(
                "Current: ${:.2} | Peak: ${:.2} | Starting: ${:.2}",
                state.current_equity, state.peak_equity, state.starting_capital
            );
            *self.is_paused.write() = true;
        }

        info!(
            "Equity update: ${:.2} (trade #{}, pnl: ${:.2}, drawdown: {:.1}%)",
            state.current_equity, state.trade_count, pnl, drawdown * 100.0
        );
    }

    fn calculate_drawdown_internal(&self, state: &EquityState) -> f64 {
        if state.peak_equity > 0.0 {
            (state.peak_equity - state.current_equity) / state.peak_equity
        } else {
            0.0
        }
    }

    /// Calculate drawdown from peak
    pub fn get_drawdown(&self) -> f64 {
        let state = self.state.read();
        self.calculate_drawdown_internal(&state)
    }

    /// Get current equity
    pub fn get_current_equity(&self) -> f64 {
        self.state.read().current_equity
    }

    /// Get peak equity
    pub fn get_peak_equity(&self) -> f64 {
        self.state.read().peak_equity
    }

    /// Get starting capital
    pub fn get_starting_capital(&self) -> f64 {
        self.state.read().starting_capital
    }

    /// Get realized P&L
    pub fn get_realized_pnl(&self) -> f64 {
        self.state.read().realized_pnl
    }

    /// Check if trading is paused due to drawdown
    pub fn is_paused(&self) -> bool {
        *self.is_paused.read()
    }

    /// Resume trading (manual override)
    pub fn resume(&self) {
        *self.is_paused.write() = false;
        warn!("Trading resumed manually after drawdown pause");
    }

    /// Calculate position size based on Kelly fraction and current equity
    pub fn calculate_position_size(&self, half_kelly_fraction: f64, sol_price: f64) -> f64 {
        let state = self.state.read();

        // Position in USD = half_kelly * current_equity
        let position_usd = half_kelly_fraction * state.current_equity;

        // Apply safety caps
        let max_position_usd = self.caps.max_position_pct * state.current_equity;
        let min_position_usd = self.caps.min_position_usd;

        let capped_position_usd = position_usd
            .min(max_position_usd)
            .max(min_position_usd);

        // Convert to SOL
        let position_sol = capped_position_usd / sol_price;

        // Apply SOL minimum
        let final_position_sol = position_sol.max(self.caps.min_position_sol);

        info!(
            "Kelly position: ${:.2} -> capped ${:.2} -> {:.2} SOL (equity: ${:.2}, kelly: {:.1}%)",
            position_usd, capped_position_usd, final_position_sol,
            state.current_equity, half_kelly_fraction * 100.0
        );

        final_position_sol
    }

    /// Get full equity state for reporting
    pub fn get_state(&self) -> EquityState {
        self.state.read().clone()
    }

    /// Get profit buffer (equity above starting capital)
    pub fn get_profit_buffer(&self) -> f64 {
        let state = self.state.read();
        (state.current_equity - state.starting_capital).max(0.0)
    }
}
