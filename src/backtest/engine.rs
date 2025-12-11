//! Backtest Engine
//!
//! Core simulation engine that replays historical data with configurable parameters.
//! Simulates all bot logic including entry/exit conditions, risk management,
//! position sizing, and Kelly compounding.

use anyhow::Result;
use chrono::{DateTime, Utc, TimeZone};
use serde::{Deserialize, Serialize};
use tracing::{info, debug};

use super::data_fetcher::HistoricalDataPoint;

/// Configuration for a single backtest run
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacktestConfig {
    // Entry conditions
    pub min_basis_spread_pct: f64,
    pub min_funding_apr_pct: f64,
    pub confidence_threshold: f64,

    // Exit conditions
    pub basis_close_threshold_pct: f64,
    pub min_hold_hours: f64,
    pub max_hold_hours: f64,

    // Risk management
    pub stop_loss_pct: f64,
    pub max_drawdown_pause_pct: f64,

    // Position sizing
    pub kelly_fraction: f64,
    pub max_position_pct: f64,

    // Leverage
    pub leverage_cap: f64,
    pub leverage_buffer_required: f64,

    // Threshold adjuster
    pub no_trade_adjust_minutes: f64,
    pub adjustment_pct: f64,

    // Starting capital
    pub starting_capital: f64,
}

impl Default for BacktestConfig {
    fn default() -> Self {
        Self {
            min_basis_spread_pct: 0.05,
            min_funding_apr_pct: 15.0,
            confidence_threshold: 0.7,
            basis_close_threshold_pct: 0.005,
            min_hold_hours: 1.0,
            max_hold_hours: 24.0,
            stop_loss_pct: 3.0,
            max_drawdown_pause_pct: 15.0,
            kelly_fraction: 0.20,
            max_position_pct: 40.0,
            leverage_cap: 1.0,
            leverage_buffer_required: 1000.0,
            no_trade_adjust_minutes: 60.0,
            adjustment_pct: 25.0,
            starting_capital: 10000.0,
        }
    }
}

/// Simulated trade record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeSimulation {
    pub id: u32,
    pub entry_time: i64,
    pub exit_time: i64,
    pub entry_spot: f64,
    pub exit_spot: f64,
    pub entry_basis: f64,
    pub exit_basis: f64,
    pub entry_funding_apr: f64,
    pub size_usd: f64,
    pub leverage: f64,
    pub pnl: f64,
    pub roi_pct: f64,
    pub hold_hours: f64,
    pub exit_reason: String,
    pub is_winner: bool,
}

/// Performance metrics from a backtest run
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacktestResult {
    pub config: BacktestConfig,
    pub total_return_pct: f64,
    pub sharpe_ratio: f64,
    pub sortino_ratio: f64,
    pub max_drawdown_pct: f64,
    pub win_rate_pct: f64,
    pub profit_factor: f64,
    pub avg_hold_hours: f64,
    pub trades_per_month: f64,
    pub return_per_trade: f64,
    pub worst_losing_streak: u32,
    pub total_trades: u32,
    pub winning_trades: u32,
    pub losing_trades: u32,
    pub final_equity: f64,
    pub peak_equity: f64,
    pub trades: Vec<TradeSimulation>,
    pub equity_curve: Vec<(i64, f64)>,
}

/// Position state during simulation
#[derive(Debug, Clone)]
struct SimPosition {
    is_open: bool,
    entry_time: i64,
    entry_spot: f64,
    entry_perp: f64,
    entry_basis: f64,
    entry_funding_apr: f64,
    size_usd: f64,
    leverage: f64,
    accumulated_funding: f64,
}

impl Default for SimPosition {
    fn default() -> Self {
        Self {
            is_open: false,
            entry_time: 0,
            entry_spot: 0.0,
            entry_perp: 0.0,
            entry_basis: 0.0,
            entry_funding_apr: 0.0,
            size_usd: 0.0,
            leverage: 1.0,
            accumulated_funding: 0.0,
        }
    }
}

pub struct BacktestEngine {
    config: BacktestConfig,
}

impl BacktestEngine {
    pub fn new(config: BacktestConfig) -> Self {
        Self { config }
    }

    /// Run a complete backtest simulation
    pub fn run(&self, data: &[HistoricalDataPoint]) -> Result<BacktestResult> {
        if data.is_empty() {
            return Ok(self.empty_result());
        }

        let mut equity = self.config.starting_capital;
        let mut peak_equity = equity;
        let mut position = SimPosition::default();
        let mut trades: Vec<TradeSimulation> = Vec::new();
        let mut equity_curve: Vec<(i64, f64)> = Vec::new();
        let mut trade_id = 0u32;
        let mut is_paused = false;
        let mut last_trade_time: i64 = 0;
        let mut current_thresholds = (
            self.config.min_basis_spread_pct,
            self.config.min_funding_apr_pct,
        );
        let mut profit_buffer = 0.0f64;

        // Track returns for Sharpe/Sortino calculation
        let mut daily_returns: Vec<f64> = Vec::new();
        let mut last_equity = equity;

        for (i, point) in data.iter().enumerate() {
            // Record equity curve hourly
            if i % 1 == 0 {
                equity_curve.push((point.timestamp, equity));
            }

            // Calculate daily returns (assuming hourly data)
            if i > 0 && i % 24 == 0 {
                let daily_return = (equity - last_equity) / last_equity;
                daily_returns.push(daily_return);
                last_equity = equity;
            }

            // Check drawdown pause
            let current_drawdown = if peak_equity > 0.0 {
                ((peak_equity - equity) / peak_equity) * 100.0
            } else {
                0.0
            };

            if current_drawdown >= self.config.max_drawdown_pause_pct {
                if !is_paused {
                    debug!("PAUSE: Drawdown {:.1}% exceeds threshold", current_drawdown);
                    is_paused = true;
                }
            } else if is_paused && current_drawdown < self.config.max_drawdown_pause_pct * 0.5 {
                is_paused = false;
            }

            // Calculate profit buffer for leverage
            profit_buffer = (equity - self.config.starting_capital).max(0.0);

            // Calculate current leverage allowed
            let allowed_leverage = if profit_buffer >= self.config.leverage_buffer_required {
                (1.0 + profit_buffer / self.config.starting_capital).min(self.config.leverage_cap)
            } else {
                1.0
            };

            if position.is_open {
                // Update position with funding
                let hours_since_entry = (point.timestamp - position.entry_time) as f64 / 3600000.0;

                // Accumulate funding (8-hour periods)
                let funding_periods = hours_since_entry / 8.0;
                position.accumulated_funding = point.funding_rate * funding_periods
                    * position.size_usd * 0.1; // Simplified funding calc

                // Calculate unrealized P&L
                let spot_pnl = (point.spot_price - position.entry_spot) / position.entry_spot
                    * position.size_usd * position.leverage;
                let perp_pnl = (position.entry_perp - point.perp_price) / position.entry_perp
                    * position.size_usd * position.leverage;
                let total_unrealized = spot_pnl + perp_pnl + position.accumulated_funding;

                // Check exit conditions
                let mut should_exit = false;
                let mut exit_reason = String::new();

                // Stop loss
                let unrealized_pct = (total_unrealized / position.size_usd) * 100.0;
                if unrealized_pct <= -self.config.stop_loss_pct {
                    should_exit = true;
                    exit_reason = "stop_loss".to_string();
                }

                // Basis converged
                if hours_since_entry >= self.config.min_hold_hours {
                    if point.basis_spread_pct.abs() <= self.config.basis_close_threshold_pct {
                        should_exit = true;
                        exit_reason = "basis_converged".to_string();
                    }
                }

                // Max hold time
                if hours_since_entry >= self.config.max_hold_hours {
                    should_exit = true;
                    exit_reason = "max_hold_time".to_string();
                }

                // Funding reversal (simplified)
                if point.funding_apr.signum() != position.entry_funding_apr.signum()
                    && hours_since_entry >= self.config.min_hold_hours
                {
                    should_exit = true;
                    exit_reason = "funding_reversal".to_string();
                }

                if should_exit {
                    // Close position
                    let final_pnl = spot_pnl + perp_pnl + position.accumulated_funding;

                    // Sanity check: limit loss
                    let max_loss = -position.size_usd;
                    let final_pnl = final_pnl.max(max_loss);

                    trade_id += 1;
                    let trade = TradeSimulation {
                        id: trade_id,
                        entry_time: position.entry_time,
                        exit_time: point.timestamp,
                        entry_spot: position.entry_spot,
                        exit_spot: point.spot_price,
                        entry_basis: position.entry_basis,
                        exit_basis: point.basis_spread_pct,
                        entry_funding_apr: position.entry_funding_apr,
                        size_usd: position.size_usd,
                        leverage: position.leverage,
                        pnl: final_pnl,
                        roi_pct: (final_pnl / position.size_usd) * 100.0,
                        hold_hours: hours_since_entry,
                        exit_reason,
                        is_winner: final_pnl > 0.0,
                    };

                    equity += final_pnl;
                    peak_equity = peak_equity.max(equity);
                    trades.push(trade);
                    position = SimPosition::default();
                    last_trade_time = point.timestamp;
                }
            } else if !is_paused {
                // Check entry conditions
                let confidence = self.calculate_confidence(point);

                let should_enter =
                    point.basis_spread_pct.abs() >= current_thresholds.0 &&
                    point.funding_apr.abs() >= current_thresholds.1 &&
                    confidence >= self.config.confidence_threshold;

                if should_enter {
                    // Calculate position size with Kelly
                    let kelly_size = equity * self.config.kelly_fraction;
                    let max_size = equity * (self.config.max_position_pct / 100.0);
                    let position_size = kelly_size.min(max_size);

                    position = SimPosition {
                        is_open: true,
                        entry_time: point.timestamp,
                        entry_spot: point.spot_price,
                        entry_perp: point.perp_price,
                        entry_basis: point.basis_spread_pct,
                        entry_funding_apr: point.funding_apr,
                        size_usd: position_size,
                        leverage: allowed_leverage,
                        accumulated_funding: 0.0,
                    };
                } else {
                    // Threshold adjustment: if no trades for a while, loosen thresholds
                    let minutes_since_trade = (point.timestamp - last_trade_time) as f64 / 60000.0;
                    if minutes_since_trade > self.config.no_trade_adjust_minutes && last_trade_time > 0 {
                        let adj_factor = 1.0 - (self.config.adjustment_pct / 100.0);
                        current_thresholds.0 = (current_thresholds.0 * adj_factor).max(0.02);
                        current_thresholds.1 = (current_thresholds.1 * adj_factor).max(5.0);
                        last_trade_time = point.timestamp; // Reset timer
                    }
                }
            }
        }

        // Close any remaining position
        if position.is_open {
            if let Some(last_point) = data.last() {
                let hours = (last_point.timestamp - position.entry_time) as f64 / 3600000.0;
                let spot_pnl = (last_point.spot_price - position.entry_spot) / position.entry_spot
                    * position.size_usd;
                let perp_pnl = (position.entry_perp - last_point.perp_price) / position.entry_perp
                    * position.size_usd;
                let final_pnl = spot_pnl + perp_pnl + position.accumulated_funding;

                trade_id += 1;
                trades.push(TradeSimulation {
                    id: trade_id,
                    entry_time: position.entry_time,
                    exit_time: last_point.timestamp,
                    entry_spot: position.entry_spot,
                    exit_spot: last_point.spot_price,
                    entry_basis: position.entry_basis,
                    exit_basis: last_point.basis_spread_pct,
                    entry_funding_apr: position.entry_funding_apr,
                    size_usd: position.size_usd,
                    leverage: position.leverage,
                    pnl: final_pnl,
                    roi_pct: (final_pnl / position.size_usd) * 100.0,
                    hold_hours: hours,
                    exit_reason: "backtest_end".to_string(),
                    is_winner: final_pnl > 0.0,
                });
                equity += final_pnl;
            }
        }

        // Calculate metrics
        let result = self.calculate_metrics(
            &trades,
            &daily_returns,
            equity,
            peak_equity,
            equity_curve,
            data,
        );

        Ok(result)
    }

    /// Calculate confidence score for a data point
    fn calculate_confidence(&self, point: &HistoricalDataPoint) -> f64 {
        let mut confidence: f64 = 0.5;

        // Higher funding APR = higher confidence
        if point.funding_apr.abs() > 30.0 {
            confidence += 0.2;
        } else if point.funding_apr.abs() > 20.0 {
            confidence += 0.1;
        }

        // Wider basis spread = higher confidence
        if point.basis_spread_pct.abs() > 0.1 {
            confidence += 0.2;
        } else if point.basis_spread_pct.abs() > 0.05 {
            confidence += 0.1;
        }

        confidence.min(1.0)
    }

    /// Calculate all performance metrics
    fn calculate_metrics(
        &self,
        trades: &[TradeSimulation],
        daily_returns: &[f64],
        final_equity: f64,
        peak_equity: f64,
        equity_curve: Vec<(i64, f64)>,
        data: &[HistoricalDataPoint],
    ) -> BacktestResult {
        let total_trades = trades.len() as u32;
        let winning_trades = trades.iter().filter(|t| t.is_winner).count() as u32;
        let losing_trades = total_trades - winning_trades;

        let win_rate_pct = if total_trades > 0 {
            (winning_trades as f64 / total_trades as f64) * 100.0
        } else {
            0.0
        };

        let total_return_pct = ((final_equity - self.config.starting_capital)
            / self.config.starting_capital) * 100.0;

        let max_drawdown_pct = self.calculate_max_drawdown(&equity_curve);

        let profit_factor = self.calculate_profit_factor(trades);

        let avg_hold_hours = if total_trades > 0 {
            trades.iter().map(|t| t.hold_hours).sum::<f64>() / total_trades as f64
        } else {
            0.0
        };

        // Calculate trades per month
        let duration_ms = if !data.is_empty() {
            (data.last().unwrap().timestamp - data.first().unwrap().timestamp) as f64
        } else {
            1.0
        };
        let months = duration_ms / (30.0 * 24.0 * 3600.0 * 1000.0);
        let trades_per_month = if months > 0.0 {
            total_trades as f64 / months
        } else {
            0.0
        };

        let return_per_trade = if total_trades > 0 {
            total_return_pct / total_trades as f64
        } else {
            0.0
        };

        let worst_losing_streak = self.calculate_worst_streak(trades);

        let sharpe_ratio = self.calculate_sharpe(daily_returns);
        let sortino_ratio = self.calculate_sortino(daily_returns);

        BacktestResult {
            config: self.config.clone(),
            total_return_pct,
            sharpe_ratio,
            sortino_ratio,
            max_drawdown_pct,
            win_rate_pct,
            profit_factor,
            avg_hold_hours,
            trades_per_month,
            return_per_trade,
            worst_losing_streak,
            total_trades,
            winning_trades,
            losing_trades,
            final_equity,
            peak_equity,
            trades: trades.to_vec(),
            equity_curve,
        }
    }

    fn calculate_max_drawdown(&self, equity_curve: &[(i64, f64)]) -> f64 {
        let mut max_dd = 0.0f64;
        let mut peak = 0.0f64;

        for (_, equity) in equity_curve {
            peak = peak.max(*equity);
            let dd = if peak > 0.0 {
                ((peak - equity) / peak) * 100.0
            } else {
                0.0
            };
            max_dd = max_dd.max(dd);
        }

        max_dd
    }

    fn calculate_profit_factor(&self, trades: &[TradeSimulation]) -> f64 {
        let gross_profit: f64 = trades.iter().filter(|t| t.pnl > 0.0).map(|t| t.pnl).sum();
        let gross_loss: f64 = trades.iter().filter(|t| t.pnl < 0.0).map(|t| t.pnl.abs()).sum();

        if gross_loss > 0.0 {
            gross_profit / gross_loss
        } else if gross_profit > 0.0 {
            999.0 // Perfect profit factor
        } else {
            0.0
        }
    }

    fn calculate_worst_streak(&self, trades: &[TradeSimulation]) -> u32 {
        let mut worst = 0u32;
        let mut current = 0u32;

        for trade in trades {
            if trade.is_winner {
                current = 0;
            } else {
                current += 1;
                worst = worst.max(current);
            }
        }

        worst
    }

    fn calculate_sharpe(&self, returns: &[f64]) -> f64 {
        if returns.len() < 2 {
            return 0.0;
        }

        let mean: f64 = returns.iter().sum::<f64>() / returns.len() as f64;
        let variance: f64 = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>()
            / (returns.len() - 1) as f64;
        let std_dev = variance.sqrt();

        if std_dev > 0.0 {
            // Annualize: assume daily returns
            let annual_return = mean * 365.0;
            let annual_std = std_dev * (365.0_f64).sqrt();
            annual_return / annual_std
        } else {
            0.0
        }
    }

    fn calculate_sortino(&self, returns: &[f64]) -> f64 {
        if returns.len() < 2 {
            return 0.0;
        }

        let mean: f64 = returns.iter().sum::<f64>() / returns.len() as f64;

        // Only consider negative returns for downside deviation
        let downside_returns: Vec<f64> = returns.iter().filter(|&&r| r < 0.0).copied().collect();

        if downside_returns.is_empty() {
            return if mean > 0.0 { 999.0 } else { 0.0 };
        }

        let downside_variance: f64 = downside_returns.iter().map(|r| r.powi(2)).sum::<f64>()
            / downside_returns.len() as f64;
        let downside_dev = downside_variance.sqrt();

        if downside_dev > 0.0 {
            let annual_return = mean * 365.0;
            let annual_downside = downside_dev * (365.0_f64).sqrt();
            annual_return / annual_downside
        } else {
            0.0
        }
    }

    fn empty_result(&self) -> BacktestResult {
        BacktestResult {
            config: self.config.clone(),
            total_return_pct: 0.0,
            sharpe_ratio: 0.0,
            sortino_ratio: 0.0,
            max_drawdown_pct: 0.0,
            win_rate_pct: 0.0,
            profit_factor: 0.0,
            avg_hold_hours: 0.0,
            trades_per_month: 0.0,
            return_per_trade: 0.0,
            worst_losing_streak: 0,
            total_trades: 0,
            winning_trades: 0,
            losing_trades: 0,
            final_equity: self.config.starting_capital,
            peak_equity: self.config.starting_capital,
            trades: Vec::new(),
            equity_curve: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_backtest_engine_empty() {
        let config = BacktestConfig::default();
        let engine = BacktestEngine::new(config);
        let result = engine.run(&[]).unwrap();
        assert_eq!(result.total_trades, 0);
    }
}
