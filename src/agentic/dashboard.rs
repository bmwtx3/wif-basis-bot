//! Dashboard Status Writer
//!
//! Writes bot status to /var/www/wif-dashboard/data/status.json for the web dashboard.

use serde::Serialize;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{info, warn};

/// Dashboard status - all metrics for web display
#[derive(Debug, Clone, Serialize)]
pub struct DashboardStatus {
    pub timestamp: String,

    // Position
    pub has_position: bool,
    pub direction: String,
    pub status: String,
    pub size_wif: f64,
    pub size_usd: f64,
    pub entry_spot: f64,
    pub entry_perp: f64,
    pub current_spot: f64,
    pub current_perp: f64,
    pub hold_hours: f64,

    // P&L
    pub spot_pnl: f64,
    pub perp_pnl: f64,
    pub funding_pnl: f64,
    pub unrealized_pnl: f64,
    pub realized_pnl: f64,
    pub total_pnl: f64,

    // Market
    pub spot_price: f64,
    pub perp_price: f64,
    pub basis_pct: f64,
    pub funding_rate: f64,
    pub funding_apr: f64,
    pub funding_velocity: f64,

    // Equity
    pub starting_capital: f64,
    pub current_equity: f64,
    pub return_pct: f64,
    pub peak_equity: f64,
    pub drawdown: f64,
    pub drawdown_pct: f64,

    // Performance
    pub total_trades: u32,
    pub win_rate: f64,
    pub profit_factor: f64,
    pub avg_win: f64,
    pub avg_loss: f64,
    pub best_trade: f64,
    pub worst_trade: f64,
    pub current_streak: i32,
    pub sharpe_ratio: f64,

    // Agentic
    pub kelly_fraction: f64,
    pub adaptive_mult: f64,
    pub confidence: f64,
    pub health_status: String,
    pub last_optimization: String,
    pub last_threshold_adj: String,

    // Bot Status
    pub bot_status: String,
    pub uptime_seconds: u64,
    pub errors_24h: u32,
}

impl Default for DashboardStatus {
    fn default() -> Self {
        Self {
            timestamp: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC").to_string(),
            has_position: false,
            direction: "NONE".to_string(),
            status: "IDLE".to_string(),
            size_wif: 0.0,
            size_usd: 0.0,
            entry_spot: 0.0,
            entry_perp: 0.0,
            current_spot: 0.0,
            current_perp: 0.0,
            hold_hours: 0.0,
            spot_pnl: 0.0,
            perp_pnl: 0.0,
            funding_pnl: 0.0,
            unrealized_pnl: 0.0,
            realized_pnl: 0.0,
            total_pnl: 0.0,
            spot_price: 0.0,
            perp_price: 0.0,
            basis_pct: 0.0,
            funding_rate: 0.0,
            funding_apr: 0.0,
            funding_velocity: 0.0,
            starting_capital: 10000.0,
            current_equity: 10000.0,
            return_pct: 0.0,
            peak_equity: 10000.0,
            drawdown: 0.0,
            drawdown_pct: 0.0,
            total_trades: 0,
            win_rate: 0.0,
            profit_factor: 0.0,
            avg_win: 0.0,
            avg_loss: 0.0,
            best_trade: 0.0,
            worst_trade: 0.0,
            current_streak: 0,
            sharpe_ratio: 0.0,
            kelly_fraction: 0.20,
            adaptive_mult: 1.0,
            confidence: 0.0,
            health_status: "HEALTHY".to_string(),
            last_optimization: "Never".to_string(),
            last_threshold_adj: "Never".to_string(),
            bot_status: "IDLE".to_string(),
            uptime_seconds: 0,
            errors_24h: 0,
        }
    }
}

/// Dashboard writer - writes status.json periodically
pub struct DashboardWriter {
    status: Arc<RwLock<DashboardStatus>>,
    output_path: String,
    start_time: std::time::Instant,
}

impl DashboardWriter {
    pub fn new() -> Self {
        Self {
            status: Arc::new(RwLock::new(DashboardStatus::default())),
            output_path: "/var/www/wif-dashboard/data/status.json".to_string(),
            start_time: std::time::Instant::now(),
        }
    }

    pub fn get_status(&self) -> Arc<RwLock<DashboardStatus>> {
        self.status.clone()
    }

    /// Write current status to file
    pub async fn write_status(&self) -> anyhow::Result<()> {
        let mut status = self.status.write().await;
        status.timestamp = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC").to_string();
        status.uptime_seconds = self.start_time.elapsed().as_secs();

        let json = serde_json::to_string_pretty(&*status)?;
        drop(status); // Release lock before I/O

        tokio::fs::write(&self.output_path, json).await?;
        Ok(())
    }

    /// Start background writer task (writes every 30 seconds)
    pub fn start_background_writer(self: Arc<Self>) {
        tokio::spawn(async move {
            info!("Dashboard writer started - updating every 30 seconds to {}", self.output_path);

            loop {
                if let Err(e) = self.write_status().await {
                    warn!("Failed to write dashboard status: {}", e);
                }

                tokio::time::sleep(tokio::time::Duration::from_secs(30)).await;
            }
        });
    }
}
